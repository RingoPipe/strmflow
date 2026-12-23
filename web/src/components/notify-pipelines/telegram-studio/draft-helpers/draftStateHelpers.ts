import type { TelegramInlineButtonTemplate, TelegramSavedTemplate } from '../../../../types/config';
import type { TelegramPosterStyle } from '../../TelegramRichPreview';
import {
  cloneInlineButtonRows,
  getBlankTemplate,
  inlineButtonsEqual,
  type TelegramTemplateEventKey,
} from '../../telegramTemplateHelpers';
import type { TelegramConfig } from '../../types';
import { sanitizeButtonsDraft, serializeButtons } from './buttonHelpers';
import type { StudioDraftSnapshot } from './types';

export function buildInitialDraft(params: {
  event: TelegramTemplateEventKey;
  eventLabel: string;
  editingTemplate?: TelegramSavedTemplate | null;
  startBlank: boolean;
  defaultStd: string;
  defaultRich: string;
  defaultButtons: TelegramInlineButtonTemplate[][];
  telegramConfig: TelegramConfig;
}) {
  const {
    event,
    eventLabel,
    editingTemplate,
    startBlank,
    defaultStd,
    defaultRich,
    defaultButtons,
    telegramConfig,
  } = params;
  const posterStyleDraft: TelegramPosterStyle =
    telegramConfig.emby_poster_style === 'poster' ? 'poster' : 'backdrop';

  if (editingTemplate) {
    return {
      stdDraft: editingTemplate.standard_template || defaultStd,
      richDraft: editingTemplate.rich_html || defaultRich,
      buttonsDraft: cloneInlineButtonRows(editingTemplate.inline_buttons ?? defaultButtons),
      posterStyleDraft,
      templateName: editingTemplate.name,
      showSaveAsBar: true,
      detachedNew: false,
    };
  }
  if (startBlank) {
    return {
      stdDraft: getBlankTemplate(event, 'standard'),
      richDraft: getBlankTemplate(event, 'rich'),
      buttonsDraft: cloneInlineButtonRows(defaultButtons),
      posterStyleDraft,
      templateName: `${eventLabel} · 自定义模板`,
      showSaveAsBar: true,
      detachedNew: false,
    };
  }
  return {
    stdDraft: (telegramConfig.custom_templates?.[event] ?? '').trim() || defaultStd,
    richDraft: (telegramConfig.custom_rich_templates?.[event] ?? '').trim() || defaultRich,
    buttonsDraft: cloneInlineButtonRows(
      telegramConfig.custom_inline_buttons?.[event] ?? defaultButtons
    ),
    posterStyleDraft,
    templateName: '',
    showSaveAsBar: false,
    detachedNew: false,
  };
}

export function toDraftSnapshot(draft: {
  stdDraft: string;
  richDraft: string;
  buttonsDraft: TelegramInlineButtonTemplate[][];
  templateName: string;
  detachedNew: boolean;
}): StudioDraftSnapshot {
  return {
    stdDraft: draft.stdDraft,
    richDraft: draft.richDraft,
    buttonsKey: serializeButtons(draft.buttonsDraft),
    templateName: draft.templateName,
    detachedNew: draft.detachedNew,
  };
}

export function buildTestTelegramConfig(params: {
  event: TelegramTemplateEventKey;
  telegramConfig: TelegramConfig;
  stdDraft: string;
  richDraft: string;
  buttonsDraft: TelegramInlineButtonTemplate[][];
  posterStyleDraft: TelegramPosterStyle;
  defaultStd: string;
  defaultRich: string;
  defaultButtons: TelegramInlineButtonTemplate[][];
}): TelegramConfig {
  const {
    event,
    telegramConfig,
    stdDraft,
    richDraft,
    buttonsDraft,
    posterStyleDraft,
    defaultStd,
    defaultRich,
    defaultButtons,
  } = params;
  const nextCustomStd = { ...(telegramConfig.custom_templates ?? {}) };
  if (stdDraft.trim() === defaultStd.trim()) {
    delete nextCustomStd[event];
  } else {
    nextCustomStd[event] = stdDraft;
  }
  const nextCustomRich = { ...(telegramConfig.custom_rich_templates ?? {}) };
  if (richDraft.trim() === defaultRich.trim()) {
    delete nextCustomRich[event];
  } else {
    nextCustomRich[event] = richDraft;
  }
  const cleanedButtons = sanitizeButtonsDraft(buttonsDraft);
  const nextCustomButtons = { ...(telegramConfig.custom_inline_buttons ?? {}) };
  if (inlineButtonsEqual(cleanedButtons, defaultButtons)) {
    delete nextCustomButtons[event];
  } else {
    nextCustomButtons[event] = cleanedButtons;
  }
  return {
    ...telegramConfig,
    emby_poster_style: posterStyleDraft,
    custom_templates: nextCustomStd,
    custom_rich_templates: nextCustomRich,
    custom_inline_buttons: nextCustomButtons,
  };
}
