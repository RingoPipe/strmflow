import type { TelegramInlineButtonTemplate, TelegramSavedTemplate } from '../../../types/config';
import type { TelegramTemplateEventKey } from '../telegram-templates/templateEngine';
import type { TelegramConfig } from '../types';

export interface StudioApplyPayload {
  standardTemplate: string;
  richHtml: string;
  inlineButtons?: TelegramInlineButtonTemplate[][] | null;
}

export interface SaveAsTemplatePayload extends StudioApplyPayload {
  id?: string;
  name: string;
  event: TelegramTemplateEventKey;
}

export interface CategoryRoutePatch {
  chat_id?: string;
  message_thread_id?: number | null;
}

export function makeSavedTemplateId(): string {
  return `tpl-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`;
}

export function findActiveSavedTemplate(
  cur: TelegramConfig,
  ev: TelegramTemplateEventKey
): TelegramSavedTemplate | null {
  const activeId = cur.active_template_ids?.[ev] ?? '';
  const saved = cur.saved_templates ?? [];
  return saved.find((t) => (!t.event || t.event === ev) && t.id === activeId) ?? null;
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

export function saveAsTemplateInConfig(
  cur: TelegramConfig,
  { id, name, event, standardTemplate, richHtml, inlineButtons }: SaveAsTemplatePayload
): TelegramConfig {
  const savedTemplates = cur.saved_templates ?? [];
  const targetId = id || makeSavedTemplateId();
  const record: TelegramSavedTemplate = {
    id: targetId,
    name,
    event,
    standard_template: standardTemplate,
    rich_html: richHtml,
    inline_buttons: inlineButtons ?? null,
  };
  const exists = savedTemplates.some((t) => t.id === targetId);
  const nextSaved = exists
    ? savedTemplates.map((t) => (t.id === targetId ? record : t))
    : [record, ...savedTemplates];
  const nextStd = { ...(cur.custom_templates ?? {}), [event]: standardTemplate };
  const nextRich = { ...(cur.custom_rich_templates ?? {}), [event]: richHtml };
  const nextButtons = { ...(cur.custom_inline_buttons ?? {}) };
  if (inlineButtons === null || inlineButtons === undefined) {
    delete nextButtons[event];
  } else {
    nextButtons[event] = inlineButtons;
  }
  const nextActiveIds = { ...(cur.active_template_ids ?? {}), [event]: targetId };
  return {
    ...cur,
    saved_templates: nextSaved,
    custom_templates: nextStd,
    custom_rich_templates: nextRich,
    custom_inline_buttons: nextButtons,
    active_template_ids: nextActiveIds,
  };
}

export function applySavedTemplateToConfig(
  cur: TelegramConfig,
  ev: TelegramTemplateEventKey,
  tpl: TelegramSavedTemplate
): TelegramConfig {
  const nextStd = { ...(cur.custom_templates ?? {}) };
  if (tpl.standard_template.trim()) {
    nextStd[ev] = tpl.standard_template;
  } else {
    delete nextStd[ev];
  }
  const nextRich = { ...(cur.custom_rich_templates ?? {}) };
  if (tpl.rich_html.trim()) {
    nextRich[ev] = tpl.rich_html;
  } else {
    delete nextRich[ev];
  }
  const nextButtons = { ...(cur.custom_inline_buttons ?? {}) };
  if (tpl.inline_buttons) {
    nextButtons[ev] = tpl.inline_buttons;
  } else {
    delete nextButtons[ev];
  }
  return {
    ...cur,
    custom_templates: nextStd,
    custom_rich_templates: nextRich,
    custom_inline_buttons: nextButtons,
    active_template_ids: { ...(cur.active_template_ids ?? {}), [ev]: tpl.id },
  };
}

export function duplicateSavedTemplateInConfig(
  cur: TelegramConfig,
  ev: TelegramTemplateEventKey,
  tpl: TelegramSavedTemplate
): { nextConfig: TelegramConfig; copyRecord: TelegramSavedTemplate } {
  const copyRecord: TelegramSavedTemplate = {
    ...tpl,
    id: makeSavedTemplateId(),
    name: `${tpl.name} 副本`,
    event: ev,
  };
  return {
    nextConfig: {
      ...cur,
      saved_templates: [copyRecord, ...(cur.saved_templates ?? [])],
    },
    copyRecord,
  };
}

export function deleteSavedTemplateFromConfig(cur: TelegramConfig, tplId: string): TelegramConfig {
  const nextSaved = (cur.saved_templates ?? []).filter((t) => t.id !== tplId);
  const nextActiveIds = { ...(cur.active_template_ids ?? {}) };
  const nextStd = { ...(cur.custom_templates ?? {}) };
  const nextRich = { ...(cur.custom_rich_templates ?? {}) };
  const nextButtons = { ...(cur.custom_inline_buttons ?? {}) };
  for (const [evKey, activeId] of Object.entries(nextActiveIds)) {
    if (activeId === tplId) {
      delete nextActiveIds[evKey];
      delete nextStd[evKey];
      delete nextRich[evKey];
      delete nextButtons[evKey];
    }
  }
  return {
    ...cur,
    saved_templates: nextSaved,
    active_template_ids: nextActiveIds,
    custom_templates: nextStd,
    custom_rich_templates: nextRich,
    custom_inline_buttons: nextButtons,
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
