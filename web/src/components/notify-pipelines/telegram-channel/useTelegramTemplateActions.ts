import { useCallback, useRef, useState } from 'react';
import type { TelegramInlineButtonTemplate, TelegramSavedTemplate } from '../../../types';
import { copyToClipboard } from '../../../utils/clipboard';
import type { TelegramPosterStyle } from '../TelegramRichPreview';
import type {
  TelegramRenderMode,
  TelegramTemplateEventKey,
} from '../telegram-templates/templateEngine';
import type { NotifyToastFn, TelegramConfig } from '../types';

function makeSavedTemplateId(): string {
  return `tpl-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`;
}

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

export function useTelegramTemplateActions({
  value,
  onChange,
  notify,
}: {
  value: TelegramConfig;
  onChange: (next: TelegramConfig) => void;
  notify?: NotifyToastFn;
}) {
  const [activeEvent, setActiveEvent] = useState<TelegramTemplateEventKey>('realtime_strm');
  const [studioOpen, setStudioOpen] = useState(false);
  const [studioStartBlank, setStudioStartBlank] = useState(false);
  const [editingTemplate, setEditingTemplate] = useState<TelegramSavedTemplate | null>(null);
  const studioTriggerRef = useRef<HTMLElement | null>(null);

  const valueRef = useRef(value);
  valueRef.current = value;
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;
  const notifyRef = useRef(notify);
  notifyRef.current = notify;
  const activeEventRef = useRef(activeEvent);
  activeEventRef.current = activeEvent;

  const commitConfig = useCallback((next: TelegramConfig) => {
    valueRef.current = next;
    onChangeRef.current(next);
  }, []);

  const patchConfig = useCallback(
    (patch: Partial<TelegramConfig>) => {
      commitConfig({ ...valueRef.current, ...patch });
    },
    [commitConfig]
  );

  const handleParseModeChange = useCallback(
    (nextMode: TelegramRenderMode) => {
      patchConfig({ parse_mode: nextMode });
    },
    [patchConfig]
  );

  const handlePresetChange = useCallback(
    (presetId: string) => {
      patchConfig({ template_preset: presetId });
    },
    [patchConfig]
  );

  const handlePosterStyleChange = useCallback(
    (next: TelegramPosterStyle) => {
      patchConfig({ emby_poster_style: next });
    },
    [patchConfig]
  );

  const openStudio = useCallback((tpl: TelegramSavedTemplate | null, blank = false) => {
    const active = typeof document !== 'undefined' ? document.activeElement : null;
    studioTriggerRef.current =
      active instanceof HTMLElement && active !== document.body ? active : null;
    setEditingTemplate(tpl);
    setStudioStartBlank(blank);
    setStudioOpen(true);
  }, []);

  const closeStudio = useCallback(() => {
    const target = studioTriggerRef.current;
    studioTriggerRef.current = null;
    setStudioOpen(false);
    setEditingTemplate(null);
    setStudioStartBlank(false);
    if (target?.isConnected) {
      queueMicrotask(() => {
        if (
          target.isConnected &&
          (!document.activeElement || document.activeElement === document.body)
        ) {
          target.focus();
        }
      });
    }
  }, []);

  const openStudioForCurrent = useCallback(() => {
    const cur = valueRef.current;
    const ev = activeEventRef.current;
    const activeId = cur.active_template_ids?.[ev] ?? '';
    const saved = cur.saved_templates ?? [];
    const activeTpl = saved.find((t) => (!t.event || t.event === ev) && t.id === activeId) ?? null;
    openStudio(activeTpl, false);
  }, [openStudio]);

  const openStudioForBlank = useCallback(() => openStudio(null, true), [openStudio]);

  const openStudioForTemplate = useCallback(
    (tpl: TelegramSavedTemplate) => openStudio(tpl, false),
    [openStudio]
  );

  const handleApplyStudio = useCallback(
    ({ standardTemplate, richHtml, inlineButtons }: StudioApplyPayload) => {
      const cur = valueRef.current;
      const ev = activeEventRef.current;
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
      commitConfig({
        ...cur,
        custom_templates: nextStd,
        custom_rich_templates: nextRich,
        custom_inline_buttons: nextButtons,
        active_template_ids: nextActiveIds,
      });
      notifyRef.current?.('success', '已更新当前事件模板草稿（点击右上角「保存配置」生效）');
    },
    [commitConfig]
  );

  const handleSaveAsTemplate = useCallback(
    ({ id, name, event, standardTemplate, richHtml, inlineButtons }: SaveAsTemplatePayload) => {
      const cur = valueRef.current;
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
      commitConfig({
        ...cur,
        saved_templates: nextSaved,
        custom_templates: nextStd,
        custom_rich_templates: nextRich,
        custom_inline_buttons: nextButtons,
        active_template_ids: nextActiveIds,
      });
      notifyRef.current?.(
        'success',
        `已保存并应用自定义模板「${name}」（点击右上角「保存配置」持久化）`
      );
    },
    [commitConfig]
  );

  const handleApplySavedTemplate = useCallback(
    (tpl: TelegramSavedTemplate) => {
      const cur = valueRef.current;
      const ev = activeEventRef.current;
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
      commitConfig({
        ...cur,
        custom_templates: nextStd,
        custom_rich_templates: nextRich,
        custom_inline_buttons: nextButtons,
        active_template_ids: { ...(cur.active_template_ids ?? {}), [ev]: tpl.id },
      });
      notifyRef.current?.('success', `已切换为我的模板「${tpl.name}」`);
    },
    [commitConfig]
  );

  const handleDuplicateSavedTemplate = useCallback(
    (tpl: TelegramSavedTemplate) => {
      const cur = valueRef.current;
      const ev = activeEventRef.current;
      const copyRecord: TelegramSavedTemplate = {
        ...tpl,
        id: makeSavedTemplateId(),
        name: `${tpl.name} 副本`,
        event: ev,
      };
      commitConfig({
        ...cur,
        saved_templates: [copyRecord, ...(cur.saved_templates ?? [])],
      });
      notifyRef.current?.('info', `已复制模板「${copyRecord.name}」`);
    },
    [commitConfig]
  );

  const handleDeleteSavedTemplate = useCallback(
    (tpl: TelegramSavedTemplate) => {
      const cur = valueRef.current;
      const nextSaved = (cur.saved_templates ?? []).filter((t) => t.id !== tpl.id);
      const nextActiveIds = { ...(cur.active_template_ids ?? {}) };
      const nextStd = { ...(cur.custom_templates ?? {}) };
      const nextRich = { ...(cur.custom_rich_templates ?? {}) };
      const nextButtons = { ...(cur.custom_inline_buttons ?? {}) };
      for (const [evKey, activeId] of Object.entries(nextActiveIds)) {
        if (activeId === tpl.id) {
          delete nextActiveIds[evKey];
          delete nextStd[evKey];
          delete nextRich[evKey];
          delete nextButtons[evKey];
        }
      }
      commitConfig({
        ...cur,
        saved_templates: nextSaved,
        active_template_ids: nextActiveIds,
        custom_templates: nextStd,
        custom_rich_templates: nextRich,
        custom_inline_buttons: nextButtons,
      });
      notifyRef.current?.('info', `已删除自定义模板「${tpl.name}」`);
    },
    [commitConfig]
  );

  const handleResetEventTemplates = useCallback(() => {
    const cur = valueRef.current;
    const ev = activeEventRef.current;
    const nextStd = { ...(cur.custom_templates ?? {}) };
    const nextRich = { ...(cur.custom_rich_templates ?? {}) };
    const nextButtons = { ...(cur.custom_inline_buttons ?? {}) };
    const nextActiveIds = { ...(cur.active_template_ids ?? {}) };
    delete nextStd[ev];
    delete nextRich[ev];
    delete nextButtons[ev];
    delete nextActiveIds[ev];
    commitConfig({
      ...cur,
      custom_templates: nextStd,
      custom_rich_templates: nextRich,
      custom_inline_buttons: nextButtons,
      active_template_ids: nextActiveIds,
    });
    notifyRef.current?.('info', '已恢复当前事件为预设默认模板');
  }, [commitConfig]);

  const handleCopyToken = useCallback(async (token: string) => {
    const ok = await copyToClipboard(token);
    if (ok) {
      notifyRef.current?.('info', `已复制变量 ${token}`);
    }
  }, []);

  const updateRoute = useCallback(
    (
      cat: TelegramTemplateEventKey,
      patch: { chat_id?: string; message_thread_id?: number | null }
    ) => {
      const cur = valueRef.current;
      const routes = { ...(cur.category_routes ?? {}) };
      const merged = { ...(routes[cat] ?? {}), ...patch };
      if (!merged.chat_id?.trim() && !merged.message_thread_id) {
        delete routes[cat];
      } else {
        routes[cat] = merged;
      }
      commitConfig({ ...cur, category_routes: routes });
    },
    [commitConfig]
  );

  return {
    activeEvent,
    setActiveEvent,
    studioOpen,
    studioStartBlank,
    editingTemplate,
    patchConfig,
    updateRoute,
    handleParseModeChange,
    handlePresetChange,
    handlePosterStyleChange,
    openStudioForCurrent,
    openStudioForBlank,
    openStudioForTemplate,
    closeStudio,
    handleApplyStudio,
    handleSaveAsTemplate,
    handleApplySavedTemplate,
    handleDuplicateSavedTemplate,
    handleDeleteSavedTemplate,
    handleResetEventTemplates,
    handleCopyToken,
  };
}
