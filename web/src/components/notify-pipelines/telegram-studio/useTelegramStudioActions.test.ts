import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { integrationsApi, type TelegramTemplateValidationResult } from '../../../api/integrations';
import { notify } from '../../../stores/toastStore';
import type { TelegramConfig } from '../types';
import {
  useTelegramStudioActions,
  type UseTelegramStudioActionsParams,
} from './useTelegramStudioActions';

vi.mock('../../../api/integrations', () => ({
  integrationsApi: {
    transpileTelegramTemplate: vi.fn(),
    testTelegramTemplate: vi.fn(),
  },
}));

vi.mock('../../../stores/toastStore', () => ({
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

describe('useTelegramStudioActions', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('resets standard, rich, and buttons drafts according to activeTab', () => {
    const stdParams = makeParams({ activeTab: 'standard', stdDraft: 'custom' });
    const { result: stdRes } = renderHook(() => useTelegramStudioActions(stdParams));
    act(() => stdRes.current.handleResetCurrent());
    expect(stdParams.setStdDraft).toHaveBeenCalledWith('default std');

    const richParams = makeParams({ activeTab: 'rich', richDraft: '<p>custom</p>' });
    const { result: richRes } = renderHook(() => useTelegramStudioActions(richParams));
    act(() => richRes.current.handleResetCurrent());
    expect(richParams.setRichDraft).toHaveBeenCalledWith('<p>default rich</p>');

    const btnParams = makeParams({ activeTab: 'buttons', buttonsDraft: [] });
    const { result: btnRes } = renderHook(() => useTelegramStudioActions(btnParams));
    act(() => btnRes.current.handleResetCurrent());
    expect(btnParams.setButtonsDraft).toHaveBeenCalledWith(btnParams.defaultButtons);
  });

  it('rejects invalid drafts and switches to the tab with errors on handleSave', () => {
    const richInvalid: TelegramTemplateValidationResult = {
      valid: false,
      standard_errors: [],
      rich_errors: [{ severity: 'error', message: 'Unclosed tag', line: 1, column: 1 }],
      warnings: [],
      previews: [],
    };
    const p1 = makeParams({ activeTab: 'standard', validation: richInvalid });
    const { result: r1 } = renderHook(() => useTelegramStudioActions(p1));
    act(() => r1.current.handleSave());
    expect(p1.handleSelectTab).toHaveBeenCalledWith('rich');
    expect(p1.onApply).not.toHaveBeenCalled();

    const stdInvalid: TelegramTemplateValidationResult = {
      valid: false,
      standard_errors: [{ severity: 'error', message: 'Bad syntax', line: 1, column: 1 }],
      rich_errors: [],
      warnings: [],
      previews: [],
    };
    const p2 = makeParams({ activeTab: 'rich', validation: stdInvalid });
    const { result: r2 } = renderHook(() => useTelegramStudioActions(p2));
    act(() => r2.current.handleSave());
    expect(p2.handleSelectTab).toHaveBeenCalledWith('standard');
    expect(p2.onApply).not.toHaveBeenCalled();

    act(() => r2.current.handleSaveNamedTemplate());
    expect(p2.onSaveAsTemplate).not.toHaveBeenCalled();
  });

  it('saves updates to an existing template or applies custom values when not editing', () => {
    const editingParams = makeParams({
      editingTemplate: {
        id: 'tpl-1',
        name: 'Saved Name',
        event: 'emby_event',
        standard_template: 'old',
        rich_html: '<p>old</p>',
      },
      stdDraft: 'new std',
      richDraft: '<p>new rich</p>',
      templateName: '   ',
    });
    const { result: editRes } = renderHook(() => useTelegramStudioActions(editingParams));
    act(() => editRes.current.handleSave());
    expect(editingParams.onSaveAsTemplate).toHaveBeenCalledWith({
      id: 'tpl-1',
      name: 'Saved Name',
      event: 'emby_event',
      standardTemplate: 'new std',
      richHtml: '<p>new rich</p>',
      inlineButtons: null,
    });
    expect(editingParams.markClean).toHaveBeenCalled();
    expect(editingParams.onClose).toHaveBeenCalled();

    const applyParams = makeParams({
      stdDraft: 'default std',
      richDraft: '<p>custom rich</p>',
      buttonsDraft: [[{ text: 'Custom', url: 'https://example.com', style: 'success' }]],
    });
    const { result: applyRes } = renderHook(() => useTelegramStudioActions(applyParams));
    act(() => applyRes.current.handleSave());
    expect(applyParams.onApply).toHaveBeenCalledWith({
      standardTemplate: '',
      richHtml: '<p>custom rich</p>',
      inlineButtons: [[{ text: 'Custom', url: 'https://example.com', style: 'success' }]],
    });
  });

  it('handles non-Error rejections in transpile and send test gracefully', async () => {
    mockedApi.transpileTelegramTemplate.mockRejectedValueOnce('raw fail');
    mockedApi.testTelegramTemplate.mockRejectedValueOnce('test fail');
    const params = makeParams({ previewCodeTab: 'rich' });
    const { result } = renderHook(() => useTelegramStudioActions(params));

    await act(async () => {
      await result.current.handleTranspile();
    });
    expect(mockedNotify).toHaveBeenCalledWith('error', '转译失败');

    await act(async () => {
      await result.current.handleSendTest('movie');
    });
    expect(mockedNotify).toHaveBeenCalledWith('error', '发送测试消息失败');
  });

  it('prevents concurrent transpile/test double-submits and ignores stale responses on event change or unmount', async () => {
    let resolveTranspile!: (val: { rich_html: string }) => void;
    mockedApi.transpileTelegramTemplate.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveTranspile = resolve;
        })
    );

    let resolveTest!: (val: { message: string }) => void;
    mockedApi.testTelegramTemplate.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveTest = resolve;
        })
    );

    const initialParams = makeParams({ open: true, event: 'emby_event' });
    const { result, rerender, unmount } = renderHook(
      (props: UseTelegramStudioActionsParams) => useTelegramStudioActions(props),
      { initialProps: initialParams }
    );

    let p1!: Promise<void>;
    let p2!: Promise<void>;
    act(() => {
      p1 = result.current.handleTranspile();
      p2 = result.current.handleTranspile();
    });
    expect(mockedApi.transpileTelegramTemplate).toHaveBeenCalledTimes(1);
    expect(result.current.transpiling).toBe(true);

    // Switch event while transpile is in flight; stale response must not overwrite new event draft
    rerender(
      makeParams({ open: true, event: 'realtime_strm', setRichDraft: initialParams.setRichDraft })
    );
    expect(result.current.transpiling).toBe(false);

    await act(async () => {
      resolveTranspile({ rich_html: '<p>stale</p>' });
      await Promise.all([p1, p2]);
    });
    expect(initialParams.setRichDraft).not.toHaveBeenCalled();
    expect(mockedNotify).not.toHaveBeenCalled();

    // Start test send, verify double-submit blocked, then unmount before it resolves
    let t1!: Promise<void>;
    let t2!: Promise<void>;
    act(() => {
      t1 = result.current.handleSendTest('single');
      t2 = result.current.handleSendTest('batch');
    });
    expect(mockedApi.testTelegramTemplate).toHaveBeenCalledTimes(1);

    unmount();
    await act(async () => {
      resolveTest({ message: 'stale test ok' });
      await Promise.all([t1, t2]);
    });
    expect(mockedNotify).not.toHaveBeenCalled();
  });
});
