import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { getToasts } from '../../../stores/toastStore';
import { makeConfig } from '../../../test/fixtures';
import { clipboardWriteTextMock } from '../../../test/setup';
import type { TelegramSavedTemplate } from '../../../types/config';
import { useTelegramTemplateActions } from './useTelegramTemplateActions';

function makeSavedTemplate(overrides: Partial<TelegramSavedTemplate> = {}): TelegramSavedTemplate {
  return {
    id: 'tpl-1',
    name: '自定义模板',
    event: 'realtime_strm',
    standard_template: '<b>{{title}}</b>',
    rich_html: '<section>{{title}}</section>',
    inline_buttons: [],
    ...overrides,
  };
}

describe('useTelegramTemplateActions', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('saves named templates, resets event templates, and copies tokens with clipboard feedback', async () => {
    const initial = makeConfig().telegram;
    const onChange = vi.fn();

    const { result } = renderHook(() => useTelegramTemplateActions({ value: initial, onChange }));

    act(() => {
      result.current.handleSaveAsTemplate({
        name: '新番播报',
        event: 'realtime_strm',
        standardTemplate: '<b>{{title}}</b>',
        richHtml: '<section>{{title}}</section>',
        inlineButtons: null,
      });
    });

    expect(onChange).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: expect.stringContaining('新番播报') })
    );

    act(() => {
      result.current.handleResetEventTemplates();
    });
    expect(onChange).toHaveBeenCalledTimes(2);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '已恢复当前事件为预设默认模板' })
    );

    // Copy token succeeds
    await act(async () => {
      await result.current.handleCopyToken('{{title}}');
    });
    expect(clipboardWriteTextMock).toHaveBeenCalledWith('{{title}}');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '已复制变量 {{title}}' })
    );

    // Copy token fails silently without adding another toast
    const toastCountBefore = getToasts().length;
    clipboardWriteTextMock.mockRejectedValueOnce(new Error('denied'));
    await act(async () => {
      await result.current.handleCopyToken('{{path}}');
    });
    expect(getToasts()).toHaveLength(toastCountBefore);
  });

  it('tracks studio modal state for blank, template, and close transitions', () => {
    const initial = makeConfig().telegram;
    const tpl = makeSavedTemplate();

    const { result } = renderHook(() =>
      useTelegramTemplateActions({ value: initial, onChange: vi.fn() })
    );

    expect(result.current.studioOpen).toBe(false);

    act(() => {
      result.current.openStudioForBlank();
    });
    expect(result.current.studioOpen).toBe(true);
    expect(result.current.studioStartBlank).toBe(true);
    expect(result.current.editingTemplate).toBeNull();

    act(() => {
      result.current.openStudioForTemplate(tpl);
    });
    expect(result.current.studioOpen).toBe(true);
    expect(result.current.studioStartBlank).toBe(false);
    expect(result.current.editingTemplate).toEqual(tpl);

    act(() => {
      result.current.closeStudio();
    });
    expect(result.current.studioOpen).toBe(false);
    expect(result.current.studioStartBlank).toBe(false);
    expect(result.current.editingTemplate).toBeNull();
  });
});
