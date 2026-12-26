import { useCallback, useEffect, useRef, useState } from 'react';
import type { TelegramSavedTemplate } from '../../../types/config';
import { notify } from '../../../stores/toastStore';
import { copyToClipboard } from '../../../utils/clipboard';
import type { TelegramPosterStyle } from '../TelegramRichPreview';
import type {
  TelegramRenderMode,
  TelegramTemplateEventKey,
} from '../telegram-templates/templateEngine';
import type { TelegramConfig } from '../types';
import {
  applySavedTemplateToConfig,
  applyStudioDraftToConfig,
  deleteSavedTemplateFromConfig,
  duplicateSavedTemplateInConfig,
  findActiveSavedTemplate,
  resetEventTemplatesInConfig,
  saveAsTemplateInConfig,
  updateCategoryRouteInConfig,
  type CategoryRoutePatch,
  type SaveAsTemplatePayload,
  type StudioApplyPayload,
} from './telegramTemplateConfigMutators';
import { useTelegramStudioModalState } from './useTelegramStudioModalState';

export type { SaveAsTemplatePayload, StudioApplyPayload };

export function useTelegramTemplateActions({
  value,
  onChange,
}: {
  value: TelegramConfig;
  onChange: (next: TelegramConfig) => void;
}) {
  const [activeEvent, setActiveEvent] = useState<TelegramTemplateEventKey>('realtime_strm');
  const { studioOpen, studioStartBlank, editingTemplate, openStudio, closeStudio } =
    useTelegramStudioModalState();

  const valueRef = useRef(value);
  valueRef.current = value;
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;
  const activeEventRef = useRef(activeEvent);
  activeEventRef.current = activeEvent;
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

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

  const openStudioForCurrent = useCallback(() => {
    const activeTpl = findActiveSavedTemplate(valueRef.current, activeEventRef.current);
    openStudio(activeTpl, false);
  }, [openStudio]);

  const openStudioForBlank = useCallback(() => openStudio(null, true), [openStudio]);

  const openStudioForTemplate = useCallback(
    (tpl: TelegramSavedTemplate) => openStudio(tpl, false),
    [openStudio]
  );

  const handleApplyStudio = useCallback(
    (payload: StudioApplyPayload) => {
      commitConfig(applyStudioDraftToConfig(valueRef.current, activeEventRef.current, payload));
      notify('success', '已更新当前事件模板草稿（点击右上角「保存配置」生效）');
    },
    [commitConfig]
  );

  const handleSaveAsTemplate = useCallback(
    (payload: SaveAsTemplatePayload) => {
      commitConfig(saveAsTemplateInConfig(valueRef.current, payload));
      notify(
        'success',
        `已保存并应用自定义模板「${payload.name}」（点击右上角「保存配置」持久化）`
      );
    },
    [commitConfig]
  );

  const handleApplySavedTemplate = useCallback(
    (tpl: TelegramSavedTemplate) => {
      commitConfig(applySavedTemplateToConfig(valueRef.current, activeEventRef.current, tpl));
      notify('success', `已切换为我的模板「${tpl.name}」`);
    },
    [commitConfig]
  );

  const handleDuplicateSavedTemplate = useCallback(
    (tpl: TelegramSavedTemplate) => {
      const { nextConfig, copyRecord } = duplicateSavedTemplateInConfig(
        valueRef.current,
        activeEventRef.current,
        tpl
      );
      commitConfig(nextConfig);
      notify('info', `已复制模板「${copyRecord.name}」`);
    },
    [commitConfig]
  );

  const handleDeleteSavedTemplate = useCallback(
    (tpl: TelegramSavedTemplate) => {
      commitConfig(deleteSavedTemplateFromConfig(valueRef.current, tpl.id));
      notify('info', `已删除自定义模板「${tpl.name}」`);
    },
    [commitConfig]
  );

  const handleResetEventTemplates = useCallback(() => {
    commitConfig(resetEventTemplatesInConfig(valueRef.current, activeEventRef.current));
    notify('info', '已恢复当前事件为预设默认模板');
  }, [commitConfig]);

  const handleCopyToken = useCallback(async (token: string) => {
    try {
      const ok = await copyToClipboard(token);
      if (ok && mountedRef.current) {
        notify('info', `已复制变量 ${token}`);
      }
    } catch {
      // Ignore clipboard permission failures.
    }
  }, []);

  const updateRoute = useCallback(
    (cat: TelegramTemplateEventKey, patch: CategoryRoutePatch) => {
      commitConfig(updateCategoryRouteInConfig(valueRef.current, cat, patch));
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
