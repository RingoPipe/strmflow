import { describe, expect, it } from 'vitest';
import type { TelegramConfig } from '../types';
import {
  appendButtonInRow,
  appendButtonRow,
  buildInitialDraft,
  buildTestTelegramConfig,
  computeCursorEdit,
  computeIndentedSelection,
  computeLineRange,
  deleteButtonAt,
  groupTemplateVariables,
  patchButtonField,
  sanitizeButtonsDraft,
  serializeButtons,
  toDraftSnapshot,
} from './studioDraftHelpers';

const baseConfig: TelegramConfig = {
  enabled: true,
  bot_token: '123:abc',
  chat_id: '-1001',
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
  emby_poster_style: 'backdrop',
};

describe('studioDraftHelpers button helpers', () => {
  it('sanitizes and serializes button rows', () => {
    const cleaned = sanitizeButtonsDraft([
      [
        { text: '  打开  ', url: ' https://example.com ', style: ' primary ' },
        { text: '   ', url: 'https://empty-text.example' },
        { text: '无链接', url: '   ' },
      ],
      [{ text: '', url: '' }],
    ]);

    expect(cleaned).toEqual([[{ text: '打开', url: 'https://example.com', style: 'primary' }]]);
    expect(serializeButtons(cleaned)).toBe(JSON.stringify(cleaned));
  });

  it('appends rows up to the 8-row limit with event-appropriate default URLs', () => {
    const embyRows = appendButtonRow([], 'emby_event');
    expect(embyRows).toEqual([[{ text: '🔗 打开链接', url: '{{emby_url}}', style: '' }]]);

    const taskRows = appendButtonRow([], 'sync_task');
    expect(taskRows).toEqual([[{ text: '🔗 打开链接', url: 'https://', style: '' }]]);

    const fullRows = Array.from({ length: 8 }, () => [
      { text: 'Btn', url: 'https://example.com', style: '' },
    ]);
    expect(appendButtonRow(fullRows, 'emby_event')).toBe(fullRows);
  });

  it('appends buttons within a row up to 4 buttons, patches fields, and deletes buttons/empty rows', () => {
    let rows = appendButtonRow([], 'sync_task');
    rows = appendButtonInRow(rows, 0);
    expect(rows[0]).toHaveLength(2);
    expect(rows[0][1]).toEqual({ text: '新按钮', url: 'https://', style: '' });

    rows = appendButtonInRow(rows, 0);
    rows = appendButtonInRow(rows, 0);
    expect(rows[0]).toHaveLength(4);
    expect(appendButtonInRow(rows, 0)[0]).toHaveLength(4);

    const patched = patchButtonField(rows, 0, 1, { text: '查看详情', url: 'https://a.test' });
    expect(patched[0][1]).toEqual({ text: '查看详情', url: 'https://a.test', style: '' });
    expect(patched[0][0]).toEqual(rows[0][0]);

    const afterSingleDelete = deleteButtonAt(patched, 0, 1);
    expect(afterSingleDelete[0]).toHaveLength(3);

    const singleRow = [[{ text: 'Only', url: 'https://only.test', style: '' }]];
    expect(deleteButtonAt(singleRow, 0, 0)).toEqual([]);
  });
});

describe('studioDraftHelpers draft state and editor text helpers', () => {
  it('builds initial drafts and test telegram configs with default pruning', () => {
    const defaultButtons = [[{ text: '默认', url: 'https://default.test', style: '' }]];
    const initial = buildInitialDraft({
      event: 'emby_event',
      eventLabel: 'Emby 通知',
      startBlank: false,
      defaultStd: 'default-std',
      defaultRich: 'default-rich',
      defaultButtons,
      telegramConfig: { ...baseConfig, emby_poster_style: 'poster' },
    });
    expect(initial.posterStyleDraft).toBe('poster');
    expect(initial.stdDraft).toBe('default-std');

    const snapshot = toDraftSnapshot({
      stdDraft: initial.stdDraft,
      richDraft: initial.richDraft,
      buttonsDraft: initial.buttonsDraft,
      templateName: '测试模板',
      detachedNew: false,
    });
    expect(snapshot.buttonsKey).toBe(JSON.stringify(defaultButtons));

    const testConfig = buildTestTelegramConfig({
      event: 'emby_event',
      telegramConfig: {
        ...baseConfig,
        custom_templates: { emby_event: 'old' },
        custom_rich_templates: { emby_event: 'old-rich' },
        custom_inline_buttons: { emby_event: [[{ text: 'X', url: 'https://x.test' }]] },
      },
      stdDraft: 'default-std',
      richDraft: 'default-rich',
      buttonsDraft: defaultButtons,
      posterStyleDraft: 'backdrop',
      defaultStd: 'default-std',
      defaultRich: 'default-rich',
      defaultButtons,
    });
    expect(testConfig.custom_templates?.emby_event).toBeUndefined();
    expect(testConfig.custom_rich_templates?.emby_event).toBeUndefined();
    expect(testConfig.custom_inline_buttons?.emby_event).toBeUndefined();
  });

  it('computes cursor edits without a textarea element, line ranges, indentation, and variable groups', () => {
    expect(computeCursorEdit('hello ', null, { wrap: ['<b>', '</b>'] })).toEqual({
      next: 'hello <b>内容</b>',
    });
    expect(computeCursorEdit('hello ', null, { insert: '{{title}}' })).toEqual({
      next: 'hello {{title}}',
    });
    expect(computeCursorEdit('hello', null, {})).toEqual({ next: 'hello' });

    expect(computeLineRange('line1\nline2\nline3', 2)).toEqual([6, 11]);
    expect(computeIndentedSelection('line1\nline2', 0, 5, 'indent')).toEqual({
      next: '  line1\nline2',
      nextStart: 2,
      nextEnd: 7,
    });
    expect(computeIndentedSelection('line1', 0, 5, 'outdent')).toBeNull();

    expect(
      groupTemplateVariables([
        { key: 'a', group: '基础' },
        { key: 'b', group: '媒体' },
        { key: 'c', group: '基础' },
      ])
    ).toEqual([
      [
        '基础',
        [
          { key: 'a', group: '基础' },
          { key: 'c', group: '基础' },
        ],
      ],
      ['媒体', [{ key: 'b', group: '媒体' }]],
    ]);
  });

  it('hydrates buildInitialDraft from editingTemplate with fallback defaults and custom_inline_buttons', () => {
    const baseCfg = baseConfig;
    const defaultButtons = [[{ text: 'Default', url: '{{emby_url}}', style: '' }]];

    const fromSaved = buildInitialDraft({
      event: 'emby_event',
      eventLabel: 'Emby 入库',
      editingTemplate: {
        id: 'tpl-saved',
        name: '我的收藏',
        event: 'emby_event',
        standard_template: '<b>{{title}}</b>',
        rich_html: '<section>{{title}}</section>',
        inline_buttons: [[{ text: 'Play', url: '{{emby_url}}', style: 'primary' }]],
      },
      startBlank: false,
      defaultStd: 'default-std',
      defaultRich: 'default-rich',
      defaultButtons,
      telegramConfig: baseCfg,
    });
    expect(fromSaved).toMatchObject({
      stdDraft: '<b>{{title}}</b>',
      richDraft: '<section>{{title}}</section>',
      templateName: '我的收藏',
      showSaveAsBar: true,
      detachedNew: false,
    });
    expect(fromSaved.buttonsDraft).toEqual([
      [{ text: 'Play', url: '{{emby_url}}', style: 'primary' }],
    ]);

    const fromSavedEmptyFields = buildInitialDraft({
      event: 'emby_event',
      eventLabel: 'Emby 入库',
      editingTemplate: {
        id: 'tpl-empty',
        name: '空字段模板',
        event: 'emby_event',
        standard_template: '',
        rich_html: '',
      },
      startBlank: false,
      defaultStd: 'default-std',
      defaultRich: 'default-rich',
      defaultButtons,
      telegramConfig: baseCfg,
    });
    expect(fromSavedEmptyFields.stdDraft).toBe('default-std');
    expect(fromSavedEmptyFields.richDraft).toBe('default-rich');
    expect(fromSavedEmptyFields.buttonsDraft).toEqual(defaultButtons);

    const fromCustomButtons = buildInitialDraft({
      event: 'emby_event',
      eventLabel: 'Emby 入库',
      startBlank: false,
      defaultStd: 'default-std',
      defaultRich: 'default-rich',
      defaultButtons,
      telegramConfig: {
        ...baseCfg,
        custom_inline_buttons: {
          emby_event: [[{ text: 'TMDB', url: '{{tmdb_url}}', style: 'success' }]],
        },
      },
    });
    expect(fromCustomButtons.buttonsDraft).toEqual([
      [{ text: 'TMDB', url: '{{tmdb_url}}', style: 'success' }],
    ]);
  });
});
