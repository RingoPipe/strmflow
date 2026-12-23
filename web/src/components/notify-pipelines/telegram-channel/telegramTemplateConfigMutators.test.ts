import { describe, expect, it } from 'vitest';
import { makeConfig } from '../../../test/fixtures';
import type { TelegramSavedTemplate } from '../../../types/config';
import type { TelegramConfig } from '../types';
import {
  applySavedTemplateToConfig,
  applyStudioDraftToConfig,
  deleteSavedTemplateFromConfig,
  duplicateSavedTemplateInConfig,
  findActiveSavedTemplate,
  makeSavedTemplateId,
  resetEventTemplatesInConfig,
  saveAsTemplateInConfig,
  updateCategoryRouteInConfig,
} from './telegramTemplateConfigMutators';

function baseTelegramConfig(overrides: Partial<TelegramConfig> = {}): TelegramConfig {
  return {
    ...makeConfig().telegram,
    ...overrides,
  };
}

describe('telegramTemplateConfigMutators', () => {
  it('generates saved template IDs with tpl- prefix and finds active saved templates', () => {
    expect(makeSavedTemplateId()).toMatch(/^tpl-/);
    const tpl: TelegramSavedTemplate = {
      id: 'tpl-a',
      name: 'Alpha',
      event: 'realtime_strm',
      standard_template: '<b>std</b>',
      rich_html: '<p>rich</p>',
    };
    const cfg = baseTelegramConfig({
      saved_templates: [tpl],
      active_template_ids: { realtime_strm: 'tpl-a' },
    });
    expect(findActiveSavedTemplate(cfg, 'realtime_strm')).toEqual(tpl);
    expect(findActiveSavedTemplate(cfg, 'sync_task')).toBeNull();
  });

  it('applies studio drafts and removes empty templates, null buttons, and active template id', () => {
    const start = baseTelegramConfig({
      custom_templates: { realtime_strm: 'old' },
      custom_rich_templates: { realtime_strm: '<p>old</p>' },
      custom_inline_buttons: {
        realtime_strm: [[{ text: 'Play', url: 'https://emby.local', style: 'primary' }]],
      },
      active_template_ids: { realtime_strm: 'tpl-a' },
    });

    const cleared = applyStudioDraftToConfig(start, 'realtime_strm', {
      standardTemplate: '   ',
      richHtml: '',
      inlineButtons: null,
    });
    expect(cleared.custom_templates?.realtime_strm).toBeUndefined();
    expect(cleared.custom_rich_templates?.realtime_strm).toBeUndefined();
    expect(cleared.custom_inline_buttons?.realtime_strm).toBeUndefined();
    expect(cleared.active_template_ids?.realtime_strm).toBeUndefined();

    const updated = applyStudioDraftToConfig(cleared, 'realtime_strm', {
      standardTemplate: '<b>new</b>',
      richHtml: '<p>new</p>',
      inlineButtons: [[{ text: 'Go', url: 'https://example.com' }]],
    });
    expect(updated.custom_templates?.realtime_strm).toBe('<b>new</b>');
    expect(updated.custom_rich_templates?.realtime_strm).toBe('<p>new</p>');
    expect(updated.custom_inline_buttons?.realtime_strm).toHaveLength(1);
  });

  it('creates and updates saved templates via saveAsTemplateInConfig', () => {
    const created = saveAsTemplateInConfig(baseTelegramConfig(), {
      name: 'Custom Card',
      event: 'emby_event',
      standardTemplate: '<b>emby</b>',
      richHtml: '<p>emby</p>',
      inlineButtons: [[{ text: 'Watch', url: 'https://emby.local' }]],
    });
    expect(created.saved_templates).toHaveLength(1);
    const createdId = created.saved_templates![0].id;
    expect(created.active_template_ids?.emby_event).toBe(createdId);
    expect(created.custom_inline_buttons?.emby_event).toHaveLength(1);

    const updated = saveAsTemplateInConfig(created, {
      id: createdId,
      name: 'Custom Card v2',
      event: 'emby_event',
      standardTemplate: '<b>emby2</b>',
      richHtml: '<p>emby2</p>',
      inlineButtons: null,
    });
    expect(updated.saved_templates).toHaveLength(1);
    expect(updated.saved_templates![0].name).toBe('Custom Card v2');
    expect(updated.custom_inline_buttons?.emby_event).toBeUndefined();
  });

  it('applies, duplicates, deletes, and resets saved templates', () => {
    const tplWithButtons: TelegramSavedTemplate = {
      id: 'tpl-1',
      name: 'Card',
      event: 'realtime_strm',
      standard_template: '<b>std</b>',
      rich_html: '<p>rich</p>',
      inline_buttons: [[{ text: 'Btn', url: 'https://example.com' }]],
    };
    const applied = applySavedTemplateToConfig(
      baseTelegramConfig({ saved_templates: [tplWithButtons] }),
      'realtime_strm',
      tplWithButtons
    );
    expect(applied.custom_templates?.realtime_strm).toBe('<b>std</b>');
    expect(applied.custom_rich_templates?.realtime_strm).toBe('<p>rich</p>');
    expect(applied.custom_inline_buttons?.realtime_strm).toHaveLength(1);
    expect(applied.active_template_ids?.realtime_strm).toBe('tpl-1');

    const emptyTpl: TelegramSavedTemplate = {
      id: 'tpl-empty',
      name: 'Empty',
      event: 'realtime_strm',
      standard_template: '  ',
      rich_html: '',
      inline_buttons: null,
    };
    const appliedEmpty = applySavedTemplateToConfig(applied, 'realtime_strm', emptyTpl);
    expect(appliedEmpty.custom_templates?.realtime_strm).toBeUndefined();
    expect(appliedEmpty.custom_rich_templates?.realtime_strm).toBeUndefined();
    expect(appliedEmpty.custom_inline_buttons?.realtime_strm).toBeUndefined();

    const { nextConfig: duplicated, copyRecord } = duplicateSavedTemplateInConfig(
      applied,
      'sync_task',
      tplWithButtons
    );
    expect(copyRecord.name).toBe('Card 副本');
    expect(copyRecord.event).toBe('sync_task');
    expect(duplicated.saved_templates).toHaveLength(2);

    const deleted = deleteSavedTemplateFromConfig(duplicated, 'tpl-1');
    expect(deleted.saved_templates).toHaveLength(1);
    expect(deleted.active_template_ids?.realtime_strm).toBeUndefined();
    expect(deleted.custom_templates?.realtime_strm).toBeUndefined();

    const reset = resetEventTemplatesInConfig(applied, 'realtime_strm');
    expect(reset.custom_templates?.realtime_strm).toBeUndefined();
    expect(reset.custom_rich_templates?.realtime_strm).toBeUndefined();
    expect(reset.custom_inline_buttons?.realtime_strm).toBeUndefined();
    expect(reset.active_template_ids?.realtime_strm).toBeUndefined();
  });

  it('sets and clears category routes', () => {
    const withRoute = updateCategoryRouteInConfig(baseTelegramConfig(), 'realtime_strm', {
      chat_id: '-100123',
      message_thread_id: 9,
    });
    expect(withRoute.category_routes?.realtime_strm).toEqual({
      chat_id: '-100123',
      message_thread_id: 9,
    });

    const cleared = updateCategoryRouteInConfig(withRoute, 'realtime_strm', {
      chat_id: '  ',
      message_thread_id: null,
    });
    expect(cleared.category_routes?.realtime_strm).toBeUndefined();
  });

  it('handles undefined optional template and route maps safely', () => {
    const bare = baseTelegramConfig({
      custom_templates: undefined,
      custom_rich_templates: undefined,
      custom_inline_buttons: undefined,
      active_template_ids: undefined,
      category_routes: undefined,
    });

    const drafted = applyStudioDraftToConfig(bare, 'realtime_strm', {
      standardTemplate: '<b>hi</b>',
      richHtml: '<p>hi</p>',
      inlineButtons: [[{ text: 'Open', url: 'https://example.com' }]],
    });
    expect(drafted.custom_templates?.realtime_strm).toBe('<b>hi</b>');

    const reset = resetEventTemplatesInConfig(bare, 'realtime_strm');
    expect(reset.custom_templates).toEqual({});
    expect(reset.custom_rich_templates).toEqual({});
    expect(reset.custom_inline_buttons).toEqual({});
    expect(reset.active_template_ids).toEqual({});

    const routed = updateCategoryRouteInConfig(bare, 'realtime_strm', { chat_id: '-1001' });
    expect(routed.category_routes?.realtime_strm).toEqual({ chat_id: '-1001' });
  });
});
