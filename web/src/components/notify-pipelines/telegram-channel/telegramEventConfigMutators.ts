import type { TelegramInlineButtonTemplate } from '../../../types/config';
import type { TelegramTemplateEventKey } from '../telegram-templates/templateEngine';
import type { TelegramConfig } from '../types';

export interface StudioApplyPayload {
  standardTemplate: string;
  richHtml: string;
  inlineButtons?: TelegramInlineButtonTemplate[][] | null;
}

export interface CategoryRoutePatch {
  chat_id?: string;
  message_thread_id?: number | null;
}

export function applyStudioDraftToConfig(
  cur: TelegramConfig,
  ev: TelegramTemplateEventKey,
  { standardTemplate, richHtml, inlineButtons }: StudioApplyPayload
): TelegramConfig {
  const nextStd = { ...(cur.custom_templates ?? {}) };
  if (standardTemplate.trim() === '') {
    delete nextStd[ev];
  } else {
    nextStd[ev] = standardTemplate;
  }
  const nextRich = { ...(cur.custom_rich_templates ?? {}) };
  if (richHtml.trim() === '') {
    delete nextRich[ev];
  } else {
    nextRich[ev] = richHtml;
  }
  const nextButtons = { ...(cur.custom_inline_buttons ?? {}) };
  if (inlineButtons === null || inlineButtons === undefined) {
    delete nextButtons[ev];
  } else {
    nextButtons[ev] = inlineButtons;
  }
  const nextActiveIds = { ...(cur.active_template_ids ?? {}) };
  delete nextActiveIds[ev];
  return {
    ...cur,
    custom_templates: nextStd,
    custom_rich_templates: nextRich,
    custom_inline_buttons: nextButtons,
    active_template_ids: nextActiveIds,
  };
}

export function resetEventTemplatesInConfig(
  cur: TelegramConfig,
  ev: TelegramTemplateEventKey
): TelegramConfig {
  const nextStd = { ...(cur.custom_templates ?? {}) };
  const nextRich = { ...(cur.custom_rich_templates ?? {}) };
  const nextButtons = { ...(cur.custom_inline_buttons ?? {}) };
  const nextActiveIds = { ...(cur.active_template_ids ?? {}) };
  delete nextStd[ev];
  delete nextRich[ev];
  delete nextButtons[ev];
  delete nextActiveIds[ev];
  return {
    ...cur,
    custom_templates: nextStd,
    custom_rich_templates: nextRich,
    custom_inline_buttons: nextButtons,
    active_template_ids: nextActiveIds,
  };
}

export function updateCategoryRouteInConfig(
  cur: TelegramConfig,
  cat: TelegramTemplateEventKey,
  patch: CategoryRoutePatch
): TelegramConfig {
  const routes = { ...(cur.category_routes ?? {}) };
  const merged = { ...(routes[cat] ?? {}), ...patch };
  if (!merged.chat_id?.trim() && !merged.message_thread_id) {
    delete routes[cat];
  } else {
    routes[cat] = merged;
  }
  return { ...cur, category_routes: routes };
}
